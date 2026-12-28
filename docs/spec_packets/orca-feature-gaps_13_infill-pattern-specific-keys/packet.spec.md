---
packet: orca-feature-gaps_13_infill-pattern-specific-keys
status: implemented
---

# Lateral-lattice, lateral-honeycomb and locked-zag sparse holders

## Goal

Ship three `claim:sparse-fill` holders: `lateral-lattice-infill`, `lateral-honeycomb-infill` and `locked-zag-infill`. Each declares only the keys its own canonical algorithm reads. `infill_shift_step` moves to `locked-zag-infill` with canonical semantics, and its non-canonical shift in `rectilinear-infill` is removed (X2).

## Why

Ticket 212 re-authors legacy draft 263 (P09). That draft already modelled each canonical pattern as a holder, but drifted in three places (158 asset row 13):

- `skin_infill_density` and `skeleton_infill_density` were typed `float` instead of `percent`.
- The two width keys were typed `float` with an invented "`0.0` = inherit" sentinel. Canonical declares them `coFloatOrPercent`, `ratio_over = nozzle_diameter`, default `100%`.
- It ignored `infill_shift_step`.

**X2 (ticket 182 asset T1, filed as ticket 236), re-derived now.**

- **Canonical behaviour.** `Layer::make_fills` (`Fill/Fill.cpp`) sets `params.horiz_move = ∓scale_(infill_shift_step) · (layer_id / 2)` only when the pattern is `ipCrossZag` or `ipLockedZag`. `PrintConfigDef::init_fff_params` declares the key with default `0.4`, range `[0, 10]`.
- **Where the shift lands inside locked zag.** `FillLockedZag::fill_surface_locked_zag` zeroes `horiz_move` for the skeleton (`zig_params.horiz_move = 0`), so canonical shifts only the skin.
- **The port's divergence.** `RectilinearInfill::run_infill` (`modules/core-modules/rectilinear-infill/src/lib.rs`) applies `±mm_to_units(infill_shift_step)` to plain rectilinear sparse and to every solid role. It declares the key with default `0.0`.

**Where the canonical behaviour lands, and why the divergence is fixed here.** Canonical shift behaviour lands in `locked-zag-infill`, on the skin only. The `rectilinear-infill` divergence is removed in this same packet, which absorbs ticket 236. It cannot be left for later:

- ADR-0067 takes a module-declared key's registry default from the alphabetically-first declaring module.
- `com.core.locked-zag-infill` sorts before `com.core.rectilinear-infill`.
- If both modules declared `infill_shift_step`, every default print would therefore start shifting rectilinear sparse and solid lines by ±0.4 mm, alternating sign each layer (`x_shift_units = ±mm_to_units(step)` by `layer_index` parity in `RectilinearInfill::run_infill`).

**CrossZag and ZigZag are distinct canonical patterns, and both stay out of this packet.** `FillCrossZag` and `FillZigZag` (`Fill/FillRectilinear.hpp`) are separate classes, both `has_consistent_pattern`. CrossZag reads `infill_shift_step` and `symmetric_infill_y_axis`, and ZigZag reads `symmetric_infill_y_axis`. Neither is required by this packet's three algorithms. They are deferred under Rule 9 to [ticket 248](../../specs/orca-feature-gap/issues/248-crosszag-and-zigzag-sparse-holders.md). When they ship, their manifests must declare `infill_shift_step` and `symmetric_infill_y_axis` identically to `locked-zag-infill` (same type, default and bounds), or the registry rejects the type disagreement or picks one default arbitrarily.

## Scope

- In:
  - `lateral-lattice-infill` (`FillLateralLattice::fill_surface`), `lateral-honeycomb-infill` (`FillLateralHoneycomb::fill_surface`), and `locked-zag-infill` (`FillLockedZag::fill_surface_locked_zag` / `fill_surface_extrusion`, plus the `Layer::make_fills` `horiz_move` and `symmetric_infill_y_axis` setup).
  - Additions to `slicer_core::fill_lines` (created by packet `orca-feature-gaps_12`):
    - `make_fill_lines` with `pattern_shift`;
    - a `fill_surface_by_multilines` line generator, without connection, which the linker owns;
    - the `horiz_move` arm of `fill_surface_by_lines`;
    - `has_consistent_pattern` (the object-bbox) grid alignment.
  - Removing `infill_shift_step` and its shift from `rectilinear-infill` (ticket 236).
  - Registration, docs, the guest rebuild.
- Out:
  - CrossZag and ZigZag holders: [ticket 248](../../specs/orca-feature-gap/issues/248-crosszag-and-zigzag-sparse-holders.md).
  - `fill_multiline` on the three modules: queue row #7. These modules emit the `multiline = 1` case and leave a `multiline` parameter seam in the kernel calls.
  - `sparse_infill_rotate_template`: ticket 221 `11(a)`. `align_infill_direction_to_model`: queue row #7. `separated_infills` / `infill_bounding_box`: queue row #5. All three patterns are `is_separable_infill_pattern`.
  - Layer-wide `LockRegionParam`. Canonical `group_fills` builds locked-zag's `lock_param` layer-wide (`append_density_param` / `append_flow_param`), keyed by density and flow. Every region on the layer, including regions with different densities such as modifier sub-regions, therefore contributes to every other region's skin/skeleton zones, and the skeleton dilation crosses region borders. This packet resolves skin and skeleton per region: [ticket 249](../../specs/orca-feature-gap/issues/249-locked-zag-cross-region-merge.md).
  - Zig-zag connection. Canonical `traverse_graph_generate_polylines` connects `has_consistent_pattern` lines along the contour. This port emits raw segments and the infill linker connects them (ADR-0025 Decision 2, already-accepted architecture). This packet adds no new divergence there.

## Depends on

- `orca-feature-gaps_12_infill-pattern-holder-mapping` (`status: draft`; must be `implemented` before Step 1). It consumes `slicer_core::fill_lines::{fill_surface_by_lines, LinesParams (derives Default), LinesOutput}` and the object-bbox-centre reference-point convention. It also relies on the production native mesh source from packet 12 Step 4b (`slicer_sdk::host::install_mesh_source_guard` installing `slicer_wasm_host::NativeMeshSource` around native layer dispatch). Without it, `slicer_sdk::host::object_bounds` returns `HostUnavailable` under integrated and hybrid native dispatch, because the thread-local `MESH_SOURCE` is otherwise installed only by `host::test_support` / `MockHost`. Packet 12's ADR-0025 amendment (pattern-specific clip boundaries) is relied on as well. It also consumes packet 12's registry-test helper pattern (`crates/slicer-config/tests/fill_holder_axis_registry_tdd.rs`).

## Design notes

### Keys

Each key is checked dead-in-canonical per Rule 3 and is live, read inside `src/libslic3r/Fill/`. No key has an `ORCA_CONFIG_PADDING` row (grep of `crates/slicer-gcode/src/serialize.rs` at authoring), so there is no S4 twin to delete.

| Key | Owner | Manifest declaration | Decision point | Canonical consumer |
|---|---|---|---|---|
| `lateral_lattice_angle_1` | lattice | `float`, `-45.0`, `[-75, 75]` | family-1 `pattern_shift = tan(a1)·print_z` | `FillLateralLattice::fill_surface` |
| `lateral_lattice_angle_2` | lattice | `float`, `45.0`, `[-75, 75]` | family-2 `pattern_shift = tan(a2)·print_z` | same |
| `infill_overhang_angle` | honeycomb | `float`, `60.0`, `[15, 75]` | `vertical_period = 3·hhp / tan(angle)`, which sets single vs double band and offsets | `FillLateralHoneycomb::fill_surface` |
| `skin_infill_depth` | locked-zag | `float`, `2.0`, `[0, 100]`, mm | `zig = offset(surface, −depth)`, `skin = surface − zig` | `FillLockedZag::fill_surface_locked_zag` |
| `infill_lock_depth` | locked-zag | `float`, `1.0`, `[0, 100]`, mm | skeleton area `= offset(zig, +lock) ∩ surface` | same |
| `skin_infill_density` | locked-zag | `percent`, `"25%"`, `[0, 100]` | skin `line_spacing = spacing/density` | same; `group_fills` `append_density_param` |
| `skeleton_infill_density` | locked-zag | `percent`, `"25%"`, `[0, 100]` | skeleton `line_spacing` | same |
| `skin_infill_line_width` | locked-zag | `float_or_percent`, `base_key = "nozzle_diameter"`, `"100%"`, `min 0` | skin extrusion width | `group_fills` → `Flow::new_from_config_width`; `FillLockedZag::fill_surface_extrusion` |
| `skeleton_infill_line_width` | locked-zag | same | skeleton extrusion width | same |
| `symmetric_infill_y_axis` | locked-zag | `bool`, `false` | mirror the expolygon about the object-bbox centre x, fill the mirrored zones intersected with the unmirrored lock region, mirror the output back, then clip it to the unmirrored region (net: `E ∩ M(E)`) | `Layer::make_fills` (`expoly.symmetric_y`), `fill_surface_by_lines` (`it->symmetric_y`) |
| `infill_shift_step` | locked-zag | `float`, `0.4`, `[0, 10]`, mm | skin `horiz_move` per layer | `Layer::make_fills` (CrossZag/LockedZag only) |

Every key table carries `group = "Infill"`, the canonical label as `display`, and a `description` naming the consumer function. Base keys read by all three modules:

- `sparse_infill_density`, `infill_direction`, `line_width`: host keys. Omit `default` (S9).
- `sparse_infill_line_width`, `initial_layer_line_width`: copy `rectilinear-infill.toml`'s tables exactly.
- `nozzle_diameter`: copy `wave-overhangs.toml`'s table; omit `default` if ADR-0075 has promoted it to a host key.

No module hardcodes the nozzle (ticket 239).

**Width semantics.** These are canonical `Flow::new_from_config_width`, with no invented sentinel.

- The registry's `expand_automatic_values` resolves a percent against `nozzle_diameter`, so the module reads millimetres via `require_abs_value(key, nozzle_mm)`.
- A plain `0` is canonical's auto width, `auto_extrusion_width(frInfill) = 1.125 · nozzle`. The module applies that arm itself, because `expand_automatic_values` auto-expands only `line_width` and `support_line_width`.
- **Spacing does not follow these keys.** Canonical locked zag spaces lines from the sparse flow (`this->spacing = surface_fill.params.spacing`). The skin and skeleton widths change only the extruded width (`mm3_per_mm`).

### Shared kernel arithmetic (`slicer_core::fill_lines`, extended)

Port units are `i64`. Canonical `pattern_shift`, `horiz_move` and line-spacing truncations are written out below. Where canonical truncates a nanometre `coord_t`, compute at 1 nm scale and convert once.

- **`make_fill_lines(poly, refpt, angle, x_margin, ls, pattern_shift)`**
  - `s = pattern_shift % ls` (truncating remainder, sign of the dividend).
  - `refpt.x −= s ≥ 0 ? s : ls + s`.
  - The bbox is merged with `align_to_grid(bbox.min, (ls, ls), refpt)` (floor semantics for negatives).
  - The lines sit at `x = aligned_min + k·ls` with `x_margin ≤ x − bbox.min ≤ width − x_margin`.
  - Each line spans `OUTER_LOW..OUTER_HIGH` of the `ExPolygonWithOffset` it is given and is rotated back by `angle`. Inside `fill_surface_by_multilines` that is the base polygon offset outward by `+0.5·multiline·spacing`, so raw `make_fill_lines` output can extend beyond the surface until the contraction clip below.
  - Equivalently, each line sits at `x ≡ refpt.x − pattern_shift (mod ls)`.
- **`fill_surface_by_multilines`, connection omitted.**
  - `density /= sweeps`.
  - `ls = trunc(spacing·multiline/density)`.
  - The base polygon is offset by `+0.5·multiline·spacing`; the overlap is 0.
  - Each sweep runs at `angle = rotate_vector.first + sweep.angle_base`, where `rotate_vector.first = infill_direction + π/2`. Lattice and honeycomb have `_layer_angle = 0`, so there is no per-layer alternation.
  - Lines are therefore parallel to `infill_direction + 90°` (mod 180°).
  - Canonical then contracts the surface by `0.5·spacing` (`offset_ex(surface, −0.5·spacing)`, falling back to the uncontracted surface if the contraction is empty), clips with `intersection_pl`, and calls `connect_infill`.
  - **Segment ends.** The modules port the contraction and the clip, emitting lines clipped to the `−0.5·s_flow` contracted polygon (packet 12's ADR-0025 amendment). The linker then re-clips at `(infill_overlap − 0.5)·line_width/density` and short-filters at `0.8·line_width/density` (`RegionRecord::sparse_spacing_mm`, `modules/core-modules/infill-linker/src/orchestrate.rs`). The effective boundary is the intersection of the two. It matches canonical only while the linker boundary contains the contraction, and the linker's short filter departs from canonical at sparse densities. That residual divergence is the linker's and is recorded against [ticket 254](../../specs/orca-feature-gap/issues/254-infill-linker-sparse-spacing-vs-canonical-flow-spacing.md). The module also applies no short drop of its own, because canonical `fill_surface_by_multilines` has none. Rule 8 case 3 measures line ends and short-segment survival against Orca.
- **`horiz_move` arm of `fill_surface_by_lines`.**
  - `horiz_move` is a canonical `float` (f32, nanometres): `(layer_id even ? −1 : +1) · scale(step) · (layer_id / 2)`, with integer division.
  - `gap_line = (int)(horiz_move / ls)`, truncating.
  - If `gap_line % 2 == 0`, then `x0 += horiz_move − gap_line·ls`.
  - Otherwise `x0 += horiz_move − (gap_line − 1)·ls`, and `n_vlines += 1`. C++ `%` and Rust `%` agree on negative operands.
  - Either branch leaves `x0 ≡ refpt.x′ + horiz_move (mod ls)`. On the odd branch the shift is always positive, so the extra line lands beyond `bbox.max`, outside every polygon, and never emits a segment. Port it for fidelity (the AC-1 helper pins it), but no emitted-count criterion depends on it.
- **`has_consistent_pattern` and alignment, in the port's world frame.** For non-full infill, the line grid aligns to the *extended object bbox* (`extended_object_bounding_box`), not to the expolygon bbox.
  - **Canonical construction.** Take the object bbox, translate it so its centre `c` is at the origin, merge it with its transpose, scale it by √2 about the origin, and translate it back by `c`.
  - **Why canonical can skip a frame step.** Canonical works in object-local coordinates where `PrintObject::bounding_box()` is centred near the origin. `fill_surface_by_lines` rotates the polygon by `−rotate_vector.first` about the origin and uses this bbox directly in that rotated frame, which is only sound because `c ≈ origin`.
  - **What the port must do.** The port's coordinates are world coordinates: objects sit anywhere on the bed, as in packet 12's AC-10 object at `(40, 60)`. The kernel must build the extended bbox about the object centre `c`, then place it in the rotated frame centred at `c.rotated(−angle)`: translate the origin-centred extended box by `c.rotated(−angle)`.
  - **The failure a verbatim port produces.** Using the unrotated world bbox together with the rotated polygon mixes frames. At `angle = π`, for example, the rotated polygon sits at `x ≈ −world x` while the bbox stays at `+world x`, so `n_vlines` and `x0` are computed for the wrong interval.
  - **Reference point.** `refpt` is `c.rotated(−angle)` as canonical computes (`rotate_vector.second.rotated(−rotate_vector.first)`).
- **Segment ends in `fill_surface_by_lines` (non-monotonic, locked zag).** `FillLockedZag` reaches `FillRectilinear::fill_surface`, which overrides `Fill::fill_surface`, so there is no prior `−0.5·spacing` inset. Each line spans `OUTER_LOW..OUTER_HIGH` of the per-zone `ExPolygonWithOffset` outer polygon, offset `−(0.5 − 0.45)·spacing`. Skin and skeleton segments therefore stop `0.05·s_flow` inside their own zone polygon, including at the skin/skeleton interface. The zone-interface ends are module geometry the linker cannot reproduce. At the outer wall the effective boundary is the intersection with the linker's `line_width/density`-based boundary, and its short filter also applies. Both are recorded against [ticket 254](../../specs/orca-feature-gap/issues/254-infill-linker-sparse-spacing-vs-canonical-flow-spacing.md), as for the lateral modules.
- **`params.locked_zag`.** It adds `π/2` to `rotate_vector.first`, so skeleton lines are perpendicular to skin lines.
- **Line direction for the full-infill-off rectilinear path.** Lines run at `angle + layer_angle(layer_id)` (mod 180°) with `layer_angle(id) = (id & 1) ? π/2 : 0`. Locked zag inherits `FillRectilinear::_layer_angle`, so skin and skeleton both alternate per layer.

### Per-module algorithm

- **`lateral-lattice-infill`.**
  - Compute `dx_i = tan(deg2rad(a_i)) · print_z` (mm).
  - Run two sweeps at `angle_base = π/2` with shifts `dx1` and `dx2`, so each family sits at `density/2`.
  - Odd `layer_id` reverses the points of every polyline. That order survives raw emit only until the linker re-chains, so the test pins it on the module output.
- **`lateral-honeycomb-infill`.**
  - `hhp = 0.5 · (4/3) · spacing · multiline / density`.
  - `vp = 3·hhp / tanf(deg2rad(angle))`.
  - `t = 3·print_z / vp`, and `ti = trunc(t)`.
  - `single = (ti + 1) % 3 != 0`.
  - `odd = ((ti + 1)/3) % 2`, and `off = odd ? hhp : 0`.
  - A single layer is one sweep `(π/2, off)` at `density · 0.75`.
  - A double layer is two sweeps `(π/2, off ∓ hp)` with `hp = (1 − (t − ti)) · hhp`, at `density · 1.5`, which `fill_surface_by_multilines` then halves per sweep.
  - Odd `layer_id` reverses the polylines.
  - `tanf` and the `float` locals are f32 in canonical. Mirror them with `f32`.
- **`locked-zag-infill`**, per region and per sparse expolygon:
  1. If `sparse_infill_density ≤ 0`, emit nothing (canonical `group_fills` `continue`).
  2. Let `E` be the expolygon and `L` the **unmirrored** lock region: the union of the region's own sparse expolygons. Canonical `group_fills` builds `LockRegionParam` (`append_density_param` / `append_flow_param`) from the unmirrored `surface.expolygon`, and `FillLockedZag::fill_surface_locked_zag` takes `union_safety_offset_ex` of it. The safety offset is sub-unit at 100 nm and is omitted.
  3. Let `S = E`, or `S = M(E)` when `symmetric_infill_y_axis`, where `M: x ↦ 2·ax − x` about `ax = object-bbox centre x` (`Layer::make_fills` mirrors `surface_fill.expolygons` in place with `ExPolygon::symmetric_y`).
  4. `zig = offset(S, −skin_infill_depth)` with jtMiter and miter limit 3 (canonical `DefaultJoinType` / `DefaultMiterLimit`; use `offset_with_miter_limit`), and `cross = S − zig`.
  5. Skeleton area `= offset(L ∩ zig, +infill_lock_depth) ∩ S`. Skin area `= L ∩ cross`.
  6. Skeleton lines come from `fill_surface_by_lines` over each skeleton-area expolygon with `locked_zag = true`, `horiz_move = 0`, and `density = skeleton_infill_density/100`. Skin lines come over each skin-area expolygon with `locked_zag = false`, `horiz_move` from `infill_shift_step`, and `density = skin_infill_density/100`.
  7. When mirrored, mirror every output point back with `M`. Canonical does this inside `fill_surface_by_lines` (`it->symmetric_y`) **before** the flow clip.
  8. Clip skeleton lines and skin lines to `L` with `clip_polylines` (canonical `generate_for_different_flow`'s `intersection_pl(polylines, region_exp)`).
  9. Emit `SparseInfill` paths: skeleton at the skeleton width, skin at the skin width, `order_lock: None`.

  **Consequence, ported deliberately (Rule 8 bug-for-bug).** With the mirror on, steps 2–8 confine the output to `E ∩ M(E)`. Canonical intersects the unmirrored lock region with the mirrored zones, so on a region asymmetric about `ax` the part `E − M(E)` receives no locked-zag fill. This is canonical behaviour, not a port defect. AC-8 pins it, and Rule 8 case 8 confirms it on the off-centre L-block. Any later decision to diverge needs a human ruling and a `docs/DEVIATION_LOG.md` row.

  A density of `0` in either zone emits no lines in that zone. Canonical asserts `density > 0.0001`, so the value is undefined there; Rule 8 case 9 records what the binary does.

<!-- snippet: parity-evidence -->
Parity evidence, per key: cite the canonical consumer (file + function) and describe its behaviour. Pin behaviour with invariant or property tests, or with ported `OrcaSlicerDocumented/tests/fff_print/` assertions (porting header per `docs/ORCASLICER_ATTRIBUTION.md`), never golden G-code. A plumbing key needs the canonical default plus a test that the value reaches its consumer. Behaviour that cannot be verified goes to the human first; only with their sign-off file a `docs/DEVIATION_LOG.md` row.

<!-- snippet: coord-system -->
- Units: 1 unit = 100 nm (10⁻⁴ mm), not OrcaSlicer's 1 nm; divide OrcaSlicer constants by 100 and convert with `Point2::from_mm` / `mm_to_units()` (`docs/08_coordinate_system.md`).

<!-- snippet: wasm-staleness -->
- Feeds guest WASM: run `cargo xtask build-guests --check` after edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness).

<!-- snippet: orca-delegation -->
## OrcaSlicer references

Read `OrcaSlicerDocumented/` through a subagent. Cite by function name, never line number. The oracle is `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` (`src/libslic3r/` only).

- `Fill/FillRectilinear.cpp`:
  - `FillLateralLattice::fill_surface`, `FillLateralHoneycomb::fill_surface`, `FillRectilinear::fill_surface_by_multilines`, `make_fill_lines`;
  - `FillRectilinear::fill_surface_by_lines` (`locked_zag` `+π/2`, `has_consistent_pattern` bbox, `horiz_move`/`gap_line`, the `symmetric_y` mirror-back);
  - `FillRectilinear::fill_surface` (LockedZag routes to `fill_surface_by_lines`);
  - `FillLockedZag::fill_surface_locked_zag`, `FillLockedZag::fill_surface_extrusion`.
- `Fill/FillRectilinear.hpp`: the `FillLateralLattice` / `FillLateralHoneycomb` `_layer_angle` overrides; the `FillZigZag` / `FillCrossZag` / `FillLockedZag` `has_consistent_pattern`.
- `Fill/Fill.cpp`:
  - `group_fills` (lattice/honeycomb params, `infill_lock_depth`/`skin_infill_depth` scaling, `symmetric_infill_y_axis` gating, `LockRegionParam` via `append_flow_param` / `append_density_param`);
  - `Layer::make_fills` (the `horiz_move` formula, CrossZag/LockedZag gate, symmetric axis = `extended_object_bounding_box().center().x()`, `f->z = print_z`, `f->layer_id`).
- `Flow.cpp` `Flow::new_from_config_width` and `Flow::auto_extrusion_width`; `MultiPoint.cpp` `MultiPoint::symmetric_y`; `ClipperUtils.hpp` `DefaultJoinType` / `DefaultMiterLimit`.
- `PrintConfig.cpp` `PrintConfigDef::init_fff_params`: the eleven declarations in § Keys.

### Rule 8 plan (closure, at `/swarm` time)

Run a live differential against installed `C:\Program Files\OrcaSlicer\orca-slicer.exe`, recording its version. Use `target/orca-vendor` presets (`prepare_orca_vendor.ps1 -RepoRoot <abs path>`; script at `docs/specs/_OLD/perf-vs-orca/evidence/orca-rig-repair/prepare_orca_vendor.ps1`) and CLI key overrides. The models are synthetic:

- a 20 × 20 × 10 mm cube;
- an L-block placed off bed centre (for the symmetric axis and the object-origin anchor).

Orca selects with `--sparse_infill_pattern <lateral-lattice|lateral-honeycomb|lockedzag|rectilinear>`. PnP selects with `--sparse_fill_holder <module>`.

| # | Pattern | Overrides | Compare |
|---|---|---|---|
| 1 | lateral-lattice | `lateral_lattice_angle_1/2` ∈ {(−45, 45), (0, 0), (75, −75)} | Per-layer family line positions mod `ls` vs `print_z`; direction ≡ `infill_direction + 90°` |
| 2 | lateral-honeycomb | `infill_overhang_angle` ∈ {15, 60, 75} | z of each single↔double transition; offsets `off ± hp` |
| 3 | lateral-lattice | default | Line ends at the `−0.5·spacing` contraction, as ported |
| 4 | lockedzag | `skin_infill_depth` ∈ {0, 2, 4}, `infill_lock_depth` ∈ {0, 1} | Skin/skeleton zone extents |
| 5 | lockedzag | `skin_infill_density` / `skeleton_infill_density` ∈ {10, 25, 50} | Per-zone pitch |
| 6 | lockedzag | `skin_infill_line_width` / `skeleton_infill_line_width` ∈ {100%, 150%, 0, 0.6} with `nozzle_diameter` ∈ {0.4, 0.6} | Per-zone extrusion width (E/mm) and unchanged pitch |
| 7 | lockedzag | `infill_shift_step` ∈ {0, 0.4, 10} on layers 0–6 | Skin x0 shift and skeleton unchanged |
| 8 | lockedzag | `symmetric_infill_y_axis` ∈ {0, 1} on the off-centre L-block | Mirror; `E − M(E)` unfilled at 1 (canonical lock-region clip) |
| 9 | lockedzag | `skin_infill_density = 0` | Record the binary's behaviour |
| 10 | rectilinear | `infill_shift_step = 0.4` (ticket 182 T1-B re-run) | ΔX = 0 between layers on sparse and solid in both |

Paste the per-case port-vs-Orca table into the closure record. Commit no Orca output. Where the binary and the oracle disagree, record both and file a ticket.

## Acceptance criteria

Every `cargo test` is teed to `target/test-output.log` and guarded with `rg 'test result: ok\. [1-9]' target/test-output.log`.

- **AC-1** `slicer_core::fill_lines::make_fill_lines` on a 20 × 20 mm square at `ls` hand-derived for spacing 0.45 mm and density 0.1.
  - Every emitted line's x in the rotated frame is congruent to `refpt.x − pattern_shift (mod ls)` for `pattern_shift ∈ {0, +ls/3, −ls/3, −2·ls − 7}` (units). This covers the negative-remainder branch.
  - The `gap_line` arm is asserted through a named private helper in `crates/slicer-core/src/fill_lines.rs`:
    - `fn apply_horiz_move(x0: i64, n_vlines: usize, horiz_move_units: f64, line_spacing: i64) -> (i64, usize)`, which is canonical's `gap_line = (int)(horiz_move / ls)` even/odd rule;
    - tested in that file's `mod tests`, because it is private;
    - expected `(x0, n_vlines)` pairs are hand-derived for `horiz_move ∈ {0, +1.5·ls, −1.5·ls, +2.5·ls, −2.5·ls}`. These values reach both branches, including `n_vlines + 1` on odd `gap_line`.

    This pins the arithmetic only. The extra line on the odd branch lies beyond `bbox.max`, so it never yields an emitted segment (AC-7).
  - The `make_fill_lines` fixture passes an `ExPolygonWithOffset` built from the input square with zero offset (`aoffset1 = 0`), so every vertex lies inside the input (+1 unit).
  - A separate case calls `fill_surface_by_multilines` (base offset `+0.5·spacing`, then the `−0.5·spacing` contraction clip) and asserts every vertex lies inside the contracted square (+1 unit), not the input.
  - A third case calls `fill_surface_by_lines` with `consistent_pattern = Some(object bbox)` centred at `(40, 60)` and `angle = π`. Its first-line x and `n_vlines` must equal the values hand-derived in the rotated frame centred at `c.rotated(−π)`. A verbatim origin-frame port fails this case.

  `cargo test -p slicer-core --lib fill_lines 2>&1 | tee target/test-output.log` (no `host-algos`)
- **AC-2** `lateral-lattice-infill` at `print_z = 2.0` mm, `infill_direction = 0`, `sparse_infill_density = 20`.
  - Every segment's direction is 90° (±0.1°).
  - Positions are in world x. The lines are vertical in world space; the sweep angle is `infill_direction + π`, so the rotated-frame `x` is `−world x`. With `lateral_lattice_angle_1 = 0` vs `−45`, family-1 world x positions move from `≡ cx (mod ls)` to `≡ cx + mm_to_units(tan(−45°)·2.0) (mod ls)`, i.e. `cx − 2 mm`. Congruences hold within ±1 unit. Here `cx` is the object-bbox centre x of an off-origin fixture with `cx ≠ cy`, and `ls` is the per-family pitch `trunc(spacing/(0.2/2))`. Family-2 positions are unchanged.
  - With `lateral_lattice_angle_2` varied the same way, family 2 moves and family 1 is unchanged.
  - At `layer_index = 1`, each polyline is the point-reversal of the `layer_index = 0` polyline at the same `print_z`.
  - Population is asserted non-empty first.

  `cargo test -p lateral-lattice-infill --test lateral_lattice_infill_tdd 2>&1 | tee target/test-output.log`
- **AC-3** `lateral-honeycomb-infill` at `sparse_infill_density = 20`.
  - For hand-derived `print_z` values on each side of the first single→double transition at `infill_overhang_angle = 60`, the module emits one family at offset `off` (single), or two families at `off ∓ hp` (double), with pitch `trunc(spacing/(0.2·0.75))` in both cases.
  - At `infill_overhang_angle = 30` the same `print_z` that was single at 60 is classified double. The value is hand-derived from `vp = 3·hhp/tan(angle)` in the test comment.
  - At the bounds endpoints `infill_overhang_angle = 15` and `75`, the first double-line layer is the first sampled `print_z ≥ 2·vp/3`. This follows from `ti = 2` being the first `(ti + 1) % 3 == 0`, with `vp` hand-derived per angle in the test comment. The test asserts the classification of the sampled layers on both sides of that z, so each endpoint pins a different transition height.

  `cargo test -p lateral-honeycomb-infill --test lateral_honeycomb_infill_tdd 2>&1 | tee target/test-output.log`
- **AC-4** `locked-zag-infill` zone geometry.
  - **Fixture.** A 20 × 20 mm square sparse region at `x ∈ [30, 50]`, `y ∈ [45, 65]`, with the object bbox equal to it via `MockHost::with_object_bounds`. That puts the centre at `(40, 55)`, off the origin with `cx ≠ cy`. Use `infill_direction = 0`, `skin_infill_depth = 2.0`, `infill_lock_depth = 0`. Every assertion below runs at `layer_index` 0 and 1, the two angle parities.
  - **Containment.** Skeleton segments lie inside the 16 × 16 mm core `[32, 48] × [47, 63]` (+1 unit). Skin segments lie inside the 2 mm ring (+1 unit).
  - **Count.** The skeleton and skin segment counts equal the values hand-derived from the extended-object-bbox grid. That grid is aligned at `refpt = c.rotated(−angle)` with pitch `trunc(s_flow/0.25)`, over each zone's `ExPolygonWithOffset` outer polygon (offset `−0.05·s_flow`: the contour shrinks and any hole grows by `0.05·s_flow`). Skeleton zones are solid squares, so each crossing line gives one segment. The skin zone is a ring: a crossing line that passes through the enlarged hole gives **two** segments, one on each side, and a line that misses the hole gives one. The hand-derived skin count is the sum over crossing lines. A module that emits one segment, ignores the hole, or mis-frames the bbox fails.
  - **`infill_lock_depth = 1.0`.** Skeleton segments lie inside the 18 × 18 mm square (+1 unit). With `W = 18 − 0.1·s_flow` mm, their along-line extent is `W` (±1 unit), and their perpendicular extent (first to last line) is the hand-derived value, which lies in `(W − 2·ls, W]`.
  - **`skin_infill_depth = 4.0`.** The same assertions hold for the 12 × 12 mm core, with `W = 12 − 0.1·s_flow`.
  - **Directions.** Skeleton direction = skin direction + 90° (±0.1°), and both rotate by 90° between `layer_index` 0 and 1.

  `cargo test -p locked-zag-infill --test locked_zag_infill_tdd 2>&1 | tee target/test-output.log`
- **AC-5** In the same fixture:
  - `skin_infill_density` 25 → 50 halves the skin pitch (to `trunc(spacing/0.5)`) and leaves the skeleton pitch unchanged.
  - `skeleton_infill_density` 25 → 50 does the converse.
  - `sparse_infill_density = 0` emits zero paths.

  `cargo test -p locked-zag-infill --test locked_zag_infill_tdd 2>&1 | tee target/test-output.log`
- **AC-6** Skin-path `Point3WithWidth.width` follows `skin_infill_line_width`:
  - `0.4` mm at `"100%"` with `nozzle_diameter = 0.4`;
  - `0.6` mm at `"100%"` with `nozzle_diameter = 0.6`;
  - `0.6` mm at `"150%"` with nozzle 0.4;
  - `0.45` mm at `0` (auto, `1.125 · 0.4`);
  - `0.55` mm at absolute `0.55`.

  Skeleton widths are unchanged across those runs, the converse holds for `skeleton_infill_line_width`, and the line pitch of both zones is identical across every width run.

  `cargo test -p locked-zag-infill --test locked_zag_infill_tdd 2>&1 | tee target/test-output.log`
- **AC-7** On AC-4's off-origin fixture (`cx ≠ cy`), with `infill_shift_step = 0.4`, on `layer_index` ∈ {0, 1, 2, 3, 4} (both parities):
  - **Frame.** This is the rotated frame of canonical `fill_surface_by_lines` at `infill_direction = 0`. On even layers (skin `rotate_vector.first = π/2`) `x′ = world y`, and on odd layers (`= π`) `x′ = −world x`.
  - **Phase.** Every skin line position satisfies `x′ ≡ refpt.x′ + horiz_move (mod ls)` within ±1 unit, where `horiz_move` follows the hand-derived sequence `{0, 0, −0.4, +0.4, −0.8}` mm and `refpt.x′ = c.rotated(−rotate_vector.first).x`.
  - **Count.** The skin segment count equals the number of grid lines intersecting the enlarged-hole ring, counting two segments per line that crosses the hole. It is hand-derived per layer and is equal across same-parity layers whatever the shift, because the extended bbox's margin absorbs `horiz_move` (canonical's odd-`gap_line` `n_vlines += 1` adds a line beyond `bbox.max` that emits nothing).
  - skeleton positions are identical to the `infill_shift_step = 0` run;
  - at `infill_shift_step = 0`, skin positions are identical across all five layers, modulo the 90° layer alternation, which is compared within same-parity layers.

  `cargo test -p locked-zag-infill --test locked_zag_infill_tdd 2>&1 | tee target/test-output.log`
- **AC-8** Symmetric mirror with canonical's lock-region clip. Fixture: an L-shaped region `E`, asymmetric about the object bbox centre `cx` (`MockHost::with_object_bounds`), with `skin_infill_depth = 2`.
  - With `symmetric_infill_y_axis = true`, every emitted vertex lies inside `E ∩ M(E)` (+1 unit), where `M: x ↦ 2·cx − x`, and the output is non-empty.
  - The part `E − M(E)`, a polygon of non-zero area hand-computed from the fixture, receives no segment.
  - With `false`, `E − M(E)` receives at least one segment. This is the negative control.
  - With `true`, the skin family's line positions are congruent (mod `ls`, within ±1 unit) to the mirror `2·cx − x` of the positions the kernel produces on the mirrored frame. The test hand-derives that grid from the extended object bbox and `refpt`.

  `cargo test -p locked-zag-infill --test locked_zag_infill_tdd 2>&1 | tee target/test-output.log`
- **AC-9** X2 is fixed in `rectilinear-infill`. With `infill_shift_step = 0.4` authored, `rectilinear-infill`'s `SparseInfill` and `TopSolidInfill` positions on `layer_index` 4 and 5 equal those with the key unauthored. The negative control is the pre-packet behaviour, which shifted them by ±0.4 mm. `cargo test -p rectilinear-infill --test rectilinear_raw_emit_tdd infill_shift_step 2>&1 | tee target/test-output.log` (the test lives in `rectilinear_raw_emit_tdd.rs`; the nonzero-count guard applies)
- **AC-10** The real registry, built with `assemble_registry(real manifests, HostChannels::from_live())` and resolved through `resolve_scope_stack`.
  - Each key in § Keys has the declared `field_type`, default and bounds.
  - Unauthored, `skin_infill_density` resolves to 25 %, `skin_infill_line_width` to `0.4` mm at nozzle 0.4, and `infill_shift_step` to `0.4`.
  - `infill_shift_step` is declared by `com.core.locked-zag-infill` only.
  - No `RegistryWarning::ModuleDefaultForHostKey` names any of the three new modules (S9).

  `cargo test -p slicer-config --test infill_pattern_keys_registry_tdd 2>&1 | tee target/test-output.log`
- **AC-11** `load_modules_from_roots` reports exactly three more core modules than before the packet (re-derive the pre-packet count at implementation time). Each of `com.core.lateral-lattice-infill`, `com.core.lateral-honeycomb-infill` and `com.core.locked-zag-infill` declares `[stage] Layer::Infill` and `holds = ["claim:sparse-fill"]`, with zero `Error` diagnostics. `cargo test -p slicer-scheduler --test scheduler_integration manifest_ingestion 2>&1 | tee target/test-output.log`
- **AC-N1** Out-of-range and wrong-typed values are rejected by `resolve_scope_stack`, each naming the key:
  - `lateral_lattice_angle_1 = -80`, `lateral_lattice_angle_2 = 80`, `infill_overhang_angle = 10`, `skin_infill_density = "101%"`, `skin_infill_depth = -1` and `infill_shift_step = 11` give `ConfigResolutionError::OutOfRange`;
  - `symmetric_infill_y_axis = "abc"` gives `TypeMismatch`.

  `cargo test -p slicer-config --test infill_pattern_keys_registry_tdd 2>&1 | tee target/test-output.log`
- **AC-N2** Claim scope, falsifiable.
  - **Fixture.** `slice_with_sparse_region` in `crates/slicer-runtime/tests/contract/native_infill_claim_resolution_tdd.rs` is extended, as a new fixture, to carry non-empty `sparse_infill_area`, `top_solid_fill` (depth 0), `bottom_solid_fill`, `internal_solid_fill` and `bridge_areas` polygons. Its `MeshIR` is seeded with the fixture object, so `object_bounds` resolves through packet 12's `NativeMeshSource` during native (`with_native_entry`) dispatch. The resolved config sets `sparse_fill_holder` to the module under test, replacing the hard-coded `"rectilinear-infill"` in `native_sparse_count`, which is generalised to return per-role counts. It also sets `top_fill_holder`, `bottom_fill_holder` and `bridge_fill_holder` (typed fields) and `internal_solid_fill_holder` (extension) **explicitly** to `"rectilinear-infill"`, so a later default change (ticket 246) cannot invert the control.
  - **For each new module, holding its real manifest claims:** sparse count > 0, and top, bottom, internal-solid, bridge and internal-bridge counts = 0.
  - **For `rectilinear-infill` under the same config:** sparse count = 0, and its top, bottom, internal-solid and bridge counts > 0.

  `cargo test -p slicer-runtime --test contract native_infill_claim_resolution 2>&1 | tee target/test-output.log`
- **AC-12** ADR-0056 Decision 4 parity gate. For each of the three new integrated modules, `run_integrated_parity` (`crates/slicer-runtime/tests/common/integrated_parity_harness.rs`) runs the same inputs through the native and the WASM legs. The fixture's `MeshIR` carries the object off the origin. `assert_parity_structural` (`crates/slicer-runtime/tests/common/parity_invariants.rs`) passes with the default tolerance. Locked zag runs with `symmetric_infill_y_axis` both on and off.

  `cargo test -p slicer-runtime --test contract integrated_parity_lateral_lattice_infill 2>&1 | tee target/test-output.log`, `… integrated_parity_lateral_honeycomb_infill …`, `… integrated_parity_locked_zag_infill …`

## Verification

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-fmt`, `cargo xtask check-literals`, `cargo xtask check-test-quality --report`
- `cargo xtask build-guests; cargo xtask build-guests --check; echo "exit=$?"` (expect `0`)
- `cargo xtask gen-config-docs --check` after regeneration
- the AC commands above
- `cargo test -p rectilinear-infill 2>&1 | tee target/test-output.log` (the whole crate after the X2 removal)

## Docs impact

- `docs/15_config_keys_reference.md`: regenerated with `cargo xtask gen-config-docs`. The `infill_shift_step` default-deviation row (`rectilinear-infill` `0.0` vs canonical `0.4`) disappears. Check: `cargo xtask gen-config-docs --check`
- `docs/adr/0056-integrated-modules-native-dispatch.md`: the three new integrated modules carry the Decision 4 parity tests, alongside packet 12's note. Check: `rg -q 'locked-zag-infill' docs/adr/0056-integrated-modules-native-dispatch.md`
- `docs/03_wit_and_manifest.md` § Known claim IDs: the `claim:sparse-fill` row names the three new holders. Check: `rg -q 'locked-zag-infill' docs/03_wit_and_manifest.md`
- `docs/01_system_architecture.md` `Layer::Infill` purpose line: add the three patterns. Check: `rg -q 'lateral-lattice' docs/01_system_architecture.md`

## Open questions

- `[FWD]` Queue row #7 (`fill_multiline`): both lateral modules go through `fill_surface_by_multilines`, which applies `multiline_fill` and, for lateral patterns with `multiline > 1`, `remove_overlapped`. Locked zag uses `fill_surface_by_lines`, which ignores `multiline`.
- `[FWD]` Ticket 221 (`sparse_infill_rotate_template`) changes `params.angle` and `fixed_angle` for all three modules. `fixed_angle` disables locked zag's `_layer_angle` alternation.
- `[FWD]` Queue row #5 (`separated_infills`): all three patterns are `is_separable_infill_pattern`, so `infill_bounding_box` re-centres the reference point and symmetric axis per component.
- Deferred to [ticket 248](../../specs/orca-feature-gap/issues/248-crosszag-and-zigzag-sparse-holders.md): CrossZag and ZigZag `claim:sparse-fill` holders. Their shared keys `infill_shift_step` and `symmetric_infill_y_axis` must match this packet's declarations.
- Deferred to [ticket 249](../../specs/orca-feature-gap/issues/249-locked-zag-cross-region-merge.md): canonical `LockRegionParam` cross-region skin/skeleton merging for multi-region layers.
- When this packet is implemented, ticket 236's fix is delivered by AC-9 and Rule 8 case 10. The closure records ticket 236 as resolved by this packet.

## Closure record

Branch: `pkt/13-infill-pattern-specific-keys`. All edits were made only in
`D:\slicerProject\pinch_n_print_cli_3`.

Ticket 236 (`infill_shift_step` default and pattern gate) is **resolved by this
packet**: AC-9 pins that `rectilinear-infill` ignores the key, AC-10 pins
`infill_shift_step` declared by `com.core.locked-zag-infill` only with canonical
default `0.4`, and Rule 8 case 10 confirms ΔX = 0 on sparse and solid moves in
both OrcaSlicer 2.5.1 and the port.

### Rule 8 live differential

Oracle binary: `C:\Program Files\OrcaSlicer\orca-slicer.exe`, output header
`; generated by OrcaSlicer 2.5.1 on 2026-12-27 at 22:26:54`. Presets:
`target/orca-vendor` (vendor version `02.08.00.16`, staged in this checkout),
`BBL/machine/Bambu Lab X1 Carbon 0.4 nozzle.json`,
`BBL/process/0.20mm Standard @BBL X1C.json`,
`BBL/filament/Bambu PLA Basic @BBL X1C.json`.

Synthetic models and raw G-code/analyzer scripts stayed under
`target/scratch/orca-diff-13/` (not committed): `cube_20x20x10.stl` (20 × 20 ×
10 mm at x,y ∈ [80,100], z ∈ [0,10]) and `lblock_offcentre.stl` (L-block bbox
[60,90] × [70,100], z ∈ [0,10], 10 mm arms, asymmetric about bbox centre x = 75).

Orca command form (overrides appended as `--key=value`):

```
"C:\Program Files\OrcaSlicer\orca-slicer.exe" --slice 0 \
  --load-settings "target\orca-vendor\BBL\machine\Bambu Lab X1 Carbon 0.4 nozzle.json;target\orca-vendor\BBL\process\0.20mm Standard @BBL X1C.json" \
  --load-filaments "target\orca-vendor\BBL\filament\Bambu PLA Basic @BBL X1C.json" \
  --arrange 0 --sparse-infill-pattern <lateral-lattice|lateral-honeycomb|lockedzag|rectilinear> \
  ...keys... --outputdir <dir> <model.stl>
```

Port command form:

```
target\debug\pnp_cli.exe slice --model <model.stl> --module-dir modules/core-modules \
  --no-default-module-paths --config <run>/config.json --output <run>/pnp.gcode --no-progress-events
```

Both sides used `layer_height = 0.2`, `initial_layer_print_height = 0.2`,
`nozzle_diameter = 0.4` (0.6 in case 6's nozzle run), `line_width = 0.45`,
`sparse_infill_line_width = 0.45`, `infill_direction = 0`,
`sparse_infill_density = 20`, `wall_loops = 2`, plus the case overrides below.
Orca's process preset ships `skin_infill_density = skeleton_infill_density =
15%` and `skin_infill_line_width = skeleton_infill_line_width = 0.45`; all
locked-zag Orca runs therefore explicitly overrode both densities to `25%` and
both widths to `100%` (the port manifest defaults) so only the packet keys
varied. Port holder selection is `sparse_fill_holder = <module short name>` in
the JSON config.

Metrics were parsed from Orca `; FEATURE: Sparse infill` and PnP `;TYPE:Sparse
infill` extrusion moves with positive relative E. Coordinates are relative to
the measured outer-wall bounding-box centre; Orca's CLI output is translated
−2 mm in Y relative to the STL on this rig, so all comparisons use
object-centre-relative positions. `s_flow = 0.40708 mm` (4071 port units) for
line_width 0.45 / layer_height 0.2.

| # | Case | OrcaSlicer 2.5.1 (measured) | PnP port (measured) | Verdict |
|---|---|---|---|---|
| 1 | lateral-lattice angles `(-45,45)`, `(0,0)`, `(75,-75)`; cube z1.0–9.2 | `ls = 4.0708 mm`; grid phases (mod ls) z1.0 `(-45,45)`: `{1.000, 3.071}` at `cx+tan(a)·z` with max phase error 0.0004 mm; `(0,0)`: all grid lines phase `0.000` (20 vertical moves/layer = each of 5 grid lines duplicated ×2 families + 10 perimeter-link moves at x_rel ±9.007); `(75,-75)`: `{0.339, 3.731}` max error 0.0005 mm; all fill lines direction 90.0° | Same `ls`; grid phases identical: `(-45,45)` max error 0.0004 mm; `(0,0)` 10 raw fill lines (5 grid lines duplicated ×2) all phase `0.000`; `(75,-75)` max error 0.0013 mm; direction 90.0° | Phase, pitch and direction parity ✓. Orca's perimeter-link contour moves are absent by ADR-0025 (linker owns connection); both emit duplicated coincident fill lines for identical sweeps |
| 2 | lateral-honeycomb `infill_overhang_angle` ∈ {15, 60, 75}; cube | 60°: single↔double transitions at z = `[1.6, 2.4, 4.0, 4.8, 6.4, 7.2, 8.8]`; 75°: `[1.2, 2.0, 2.2, 3.0, 3.4, 4.2, 4.4, 5.2]`; 15°: no transition in z 0–10 mm (first at 2·vp/3 = 10.128 mm), all single; sample phases match formulas (e.g. 60° z8.8 double `1.041`, z9.0 `0.694/0.695`; 75° z1.0 double `1.018`, z1.2 single `1.357`) | 60°: identical transitions `[1.6, 2.4, 4.0, 4.8, 6.4, 7.2, 8.8]`; 75°: identical `[1.2, 2.0, 2.2, 3.0, 3.4, 4.2, 4.4, 5.2]`; 15°: no transition, all single; phases identical to 3 decimals at every sampled layer | Transition z, single/double classification and `off ∓ hp` phases parity ✓ |
| 3 | lateral-lattice default `(-45,45)` line ends; cube | z1.0/4.2/8.0: vertical fill lines span y_rel `[-9.007, +9.007]` (18.014 mm) | Same layers: span `[-8.825, +8.825]` (17.65 mm) | Port applies canonical `−0.5·s_flow` contraction inside the zone; the 0.182 mm/side outer-boundary delta is the host sparse-area/wall-partition + linker clip boundary (ticket 254), not the pattern kernel |
| 4 | locked-zag `skin_infill_depth` ∈ {0,2,4} × `infill_lock_depth` ∈ {0,1}; cube layer0 | pitch 1.628 mm in both zones. sk0/lk0-1: skeleton x ±8.14, y ±8.97, 11 lines. sk2/lk0: skeleton x ±6.51, y ±6.97 (9 lines), skin x ±8.97, y ±8.14, 21 skin segs. sk2/lk1: skeleton x ±6.51, y ±7.97. sk4/lk0: skeleton x ±3.26 (5 lines), y ±4.97, skin 19 segs. sk4/lk1: skeleton x ±4.89 (7 lines), y ±5.97 | Same pitch. sk0/lk0-1: skeleton x ±8.14, y ±8.96, 11 lines. sk2/lk0: skeleton x ±6.51, y ±7.05 (9 lines), skin x ±8.96, y ±8.14, 20 skin segs. sk2/lk1: skeleton x ±6.51, y ±8.05. sk4/lk0: skeleton x ±4.89 (7 lines), y ±5.05, skin 18 segs. sk4/lk1: skeleton x ±4.89 (7 lines), y ±6.05 | Zone layout, depth and lock growth parity ✓. Skeleton y extent differs by +0.08 mm (port host wall inset); sk4/lk0 includes one extra boundary grid line at |x|=4.885 in port and Orca has extra perimeter-link segments (ADR-0025) |
| 5 | locked-zag skin/skeleton density ∈ {10,25,50}; cube | pitch (skin/skeleton, mm): 25/25 `1.628/1.628`; 10/25 `4.071/1.628`; 50/25 `0.814/1.628`; 25/10 `1.628/4.071`; 25/50 `1.628/0.814`; E/mm constant per zone 0.0291 | identical pitch table `1.628/1.628`, `4.071/1.628`, `0.814/1.628`, `1.628/4.071`, `1.628/0.814`; E/mm constant per zone 0.0333 | Per-zone density → pitch parity ✓ (absolute E/mm offset is the emitter flow-area model, not spacing) |
| 6 | locked-zag skin/skeleton line width ∈ {100%, 150%, 0, 0.6} × nozzle ∈ {0.4, 0.6}; cube; pitch per zone | E/mm skin/skeleton: 100%@0.4 `0.0291/0.0291`; skin 150% `0.0454/0.0291`; skin 0 `0.0332/0.0291` (auto ratio 1.141 ≈ 1.125); skin 0.6 `0.0454/0.0291`; skel 150% `0.0291/0.0454`; skel 0 `0.0291/0.0332`; skel 0.6 `0.0291/0.0454`; both 100%@nozzle0.6 `0.0454/0.0454`; pitch unchanged `1.628/1.628` in every run | E/mm: 100%@0.4 `0.0333/0.0333`; skin 150% `0.0499/0.0333`; skin 0 `0.0374/0.0333` (auto ratio 1.123); skin 0.6 `0.0499/0.0333`; skel 150% `0.0333/0.0499`; skel 0 `0.0333/0.0374`; skel 0.6 `0.0333/0.0499`; both 100%@nozzle0.6 `0.0499/0.0499`; pitch unchanged `1.628/1.628` in every run | Width key → per-zone extrusion width, plain-0 auto (`1.125·nozzle`) and nozzle-0.6 scaling parity ✓; zone cross-independence and unchanged pitch ✓. Port absolute E/mm is ~14% higher (emitter flow-area model, pre-existing) |
| 7 | locked-zag `infill_shift_step` ∈ {0, 0.4, 10}; cube layers 0–6 | skin phase (mm, mod ls): step 0 `{0,0,0,0,0,0,0}`; step 0.4 `{0,0,-0.400,+0.400,-0.800,+0.800,+0.428}` (layer 6 = −1.2 mod 1.628); step 10 `{0,0,-0.230,+0.230,-0.460,+0.460,-0.690}`; skeleton line positions identical across all shift steps (`-6.51,-4.89,-3.26,-1.63,…`, 9 lines/layer) | step 0 `{0,0,0,0,0,0,0}`; step 0.4 `{0,0,-0.400,+0.400,-0.800,+0.800,+0.428}`; step 10 `{0,0,-0.230,+0.230,-0.459,+0.459,-0.689}`; skeleton positions identical across all runs and equal to Orca | Skin shift phase parity ✓; skeleton `horiz_move = 0` invariance ✓ |
| 8 | locked-zag `symmetric_infill_y_axis` ∈ {0,1} on off-centre L-block; `infill_lock_depth` 1 (and extra lock 0) | sym=0/lk1: 40.6% of sampled sparse length in E−M(E), 59.4% in E∩M(E) (negative control fills E−M(E)). sym=1/lk1: all vertices inside E∩M(E) within 0.06 mm (no interior E−M(E) move; ≤1.6% length in the 0.1 mm boundary band); 277 verts, 1031.3 mm. sym=0/lk0: 41.1% in E−M(E). sym=1/lk0: 0.0% and 0 verts in E−M(E) | sym=0/lk1: 39.3% in E−M(E), 60.7% in E∩M(E). sym=1/lk1: confined to E∩M(E) within 0.06 mm (max left-arm y_rel −4.944; no interior E−M(E) move; ≤2.2% in the 0.1 mm boundary band); 264 verts, 1075.4 mm. sym=0/lk0: 39.5% in E−M(E). sym=1/lk0: 0.0% and 0 verts in E−M(E) | Canonical mirror + unmirrored lock-region clip parity ✓: E−M(E) unfilled at sym=1 on both; boundary residual ≤0.06 mm, length delta ~4% from the linker boundary (ticket 254) |
| 9 | locked-zag `skin_infill_density = 0`; cube shells 0/0 | Binary produced no G-code: timed out after 180 s (first attempt) and 60 s (rerun); canonical asserts `density > 0.0001` so the value is undefined | Emits zero paths in the skin zone and skeleton only: layer0 skeleton 9 lines, pitch 1.628 mm, E/mm 0.0333, no skin segments | Recorded: Orca 2.5.1 hangs/never exits at skin density 0; port's defined zero-skin-zone behaviour emits skeleton only (matches AC-5/gate rule) |
| 10 | rectilinear `infill_shift_step = 0.4` vs `0`; cube shells 4/4 (ticket 182 T1-B re-run) | Sparse phases constant across layers despite 0/90 alternation (`{0.000,0.215,0.429,0.644}` mod 2.25 mm at z1.0/1.2/1.4/1.6); shift 0 vs 0.4 G1 extrusion move lists identical (2585 moves, max XYΔ 0.0); solid top/bottom/internal-solid moves identical | Sparse phases constant across layers (`2.222` mod 2.25 mm at z0.8–1.4; direction constant per ticket 250); shift 0 vs 0.4 G1 extrusion move lists identical (3039 moves, max XYΔ 0.0); bottom/top/internal-solid moves identical | ΔX = 0 on sparse and solid in both ✓; ticket 236 confirmed fixed. Port rectilinear layer alternation remains ticket 250 (pre-existing) |

### Deviations and notes

- **AC-8 fixture lock depth.** The AC-8 unit fixture holds `infill_lock_depth = 0`
  so the mirror/lock-region clip (`E ∩ M(E)` confinement, `E − M(E)` unfilled) is
  isolated from the lock-depth dilation overlap. Rule 8 case 8 runs both
  `infill_lock_depth = 1` (canonical default) and `0`; on the live L-block both
  Orca 2.5.1 and the port stay within 0.06 mm of the outer `E ∩ M(E)` boundary
  with no interior `E − M(E)` move. Port `locked-zag-infill` implements steps
  2–8 verbatim (unmirrored `L` lock region, mirrored `S` fill, mirror-back before
  the `L` clip).
- **Orca process-preset locked-zag defaults.** The installed 0.20 mm X1C process
  preset declares `skin_infill_density = skeleton_infill_density = 15%` and
  `skin/skeleton_infill_line_width = 0.45`, differing from canonical PrintConfig
  defaults (25% and 100%). Rule 8 locked-zag runs pinned those to the packet's
  manifest defaults (25%, 100%) on both CLIs; this is why case 4's initial
  Orca pitch was 2.714 mm before the override was aligned.
- **Absolute E/mm model.** Port E/mm for a 0.4 mm locked-zag zone is 0.0333 vs
  Orca 0.0291 (~14% higher) because the emitter's extrusion-area model differs
  from Orca's rounded-rectangle Flow; width ratios, auto-width ratio
  (1.125·nozzle), cross-zone independence and pitch invariance match.
- **Boundary / connector differences.** Orca emits perimeter-link traversal
  extrusions inside the `Sparse infill` feature (canonical
  `traverse_graph_generate_polylines`); the port emits raw segments and the
  linker owns connection (ADR-0025), so Orca segment/vertex counts include link
  segments. Port skeleton y extents at case 4 differ by +0.08 mm (host wall
  inset/sparse boundary) and one boundary grid line at `skin_depth = 4,
  lock_depth = 0` falls inside the port zone but outside Orca's slightly tighter
  quantized zone. Outer wall/sparse boundary and short-filter residuals remain
  ticket 254.
- **Case 9 undefined canonical input.** `skin_infill_density = 0` tripped the
  canonical assertion guard (`density > 0.0001`); Orca 2.5.1 produced no G-code
  within 180 s / 60 s. The port short-circuits the zero-density zone (AC-5).
- **Orca output coordinate translation.** On this rig Orca's CLI gcode is
  translated −2 mm in Y relative to the STL for both synthetic models; all
  comparisons were computed relative to each side's measured outer-wall
  bounding-box centre, so the translation cancels.

### Verification summary

- `cargo xtask build-guests --sync-locks && cargo xtask build-guests && cargo xtask build-guests --check`
  → exit 0 (fresh; lock convergence clean).
- `cargo build --workspace`, `cargo check --workspace --all-targets`,
  `cargo clippy --workspace --all-targets -- -D warnings` → exit 0.
- `cargo xtask check-fmt`, `cargo xtask check-literals`,
  `cargo xtask check-test-quality` → 0 findings / exit 0.
- `cargo xtask gen-config-docs --check` → exit 0; the only deviation-table
  change is removal of the `infill_shift_step` rectilinear row, plus the new
  module key rows.
- AC-1 (`slicer-core --lib fill_lines`), AC-2, AC-3, AC-4/5/6/7/8
  (`rectilinear_raw_emit_tdd infill_shift_step`), AC-9 (whole
  `rectilinear-infill` crate), AC-10/AC-N1 (`infill_pattern_keys_registry_tdd`),
  AC-11 (`manifest_ingestion`), AC-N2 (`native_infill_claim_resolution`), AC-12
  (three `integrated_parity_*_infill` tests) all green, every run tee'd to
  `target/test-output.log`.
- Property lane: `cargo check -p rectilinear-infill --features property_testing
  --all-targets` green. `cargo xtask test --summary --properties --tier routine`
  was run at closure and reported `missing_property_execution:
  gyroid-infill/lib/gyroid_infill discovery failed with status 101` — a
  pre-existing compile error in `modules/core-modules/gyroid-infill/src/property_tests.rs`
  (`fill_expolygon` called with 7 arguments after its signature grew to 10 in
  packet 11), in code this packet does not touch. Recorded as an out-of-packet
  gap, not caused by this change.
- No Orca output or scratch artifacts committed (`target/scratch/orca-diff-13/`
  is untracked/ignored).
